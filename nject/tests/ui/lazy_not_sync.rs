use nject::Lazy;

fn require_sync<T: Sync>() {}

fn main() {
    require_sync::<Lazy<u32>>();
}
