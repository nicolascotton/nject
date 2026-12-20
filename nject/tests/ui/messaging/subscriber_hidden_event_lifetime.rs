use nject::subscriber;

pub struct Renamed<'a> {
    pub old: &'a str,
}

// The event's lifetime is hidden: write it, `&Renamed<'_>`.
#[subscriber]
fn on_renamed(event: &Renamed) {
    let _ = event.old;
}

fn main() {}
