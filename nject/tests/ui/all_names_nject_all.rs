use nject::provider;

mod user {
    pub struct All<T>(pub T);
}

// A type of the user named `All` isn't the collection input: it must be qualified.
mod shadowed {
    use super::user::All;
    use nject::provider;

    #[provider]
    #[provide(u8, 1)]
    #[provide(u16, |xs: All<u8>| xs.0.into())]
    struct App;
}

// `All` comes from nject, like any other item.
#[provider]
#[provide(u8, 1)]
#[provide(u16, |xs: All<u8>| xs.map(u16::from).sum())]
struct NotImported;

fn main() {}
