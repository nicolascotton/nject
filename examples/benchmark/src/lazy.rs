use core::cell::OnceCell;
use core::hint::black_box;
use nject::{Lazy, provider};
use test::Bencher;

struct Manual {
    config: u64,
    value: OnceCell<u32>,
}

impl Manual {
    #[inline]
    fn get(&self) -> &u32 {
        self.value
            .get_or_init(|| self.config.wrapping_mul(5) as u32)
    }
}

#[provider]
#[scope(#[arg] u8)]
struct App {
    #[provide]
    config: u64,
    #[lazy(|config: &u64| config.wrapping_mul(5) as u32)]
    value: Lazy<u32>,
}

#[bench]
fn cached_manual(b: &mut Bencher) {
    let app = Manual {
        config: 2,
        value: OnceCell::from(10),
    };
    b.iter(|| black_box(&app).get());
}

#[bench]
fn cached(b: &mut Bencher) {
    let app = App {
        config: 2,
        value: Lazy::initialized(10),
    };
    b.iter(|| black_box(&app).provide::<&u32>());
}

#[bench]
fn first_manual(b: &mut Bencher) {
    b.iter(|| {
        let app = black_box(Manual {
            config: 2,
            value: OnceCell::new(),
        });
        *black_box(app.get())
    });
}

#[bench]
fn first(b: &mut Bencher) {
    b.iter(|| {
        let app = black_box(App {
            value: Lazy::uninit(),
            config: 2,
        });
        *black_box(app.provide::<&u32>())
    });
}

#[bench]
fn create_scope_and_resolve(b: &mut Bencher) {
    let app = App {
        config: 2,
        value: Lazy::initialized(10),
    };
    b.iter(|| {
        let scope = black_box(app.scope(black_box(1)));
        (*scope.provide::<&u8>(), *scope.provide::<&u32>())
    });
}
