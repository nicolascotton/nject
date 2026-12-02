use nject::provider;

#[provider]
struct Provider;

fn main() {
    let _ = Provider.iter::<u8>().count();
}
