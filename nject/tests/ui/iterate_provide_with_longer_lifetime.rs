use nject::provider;

trait Greeter {
    fn greet(&self) -> &str;
}

struct Borrowed<'a>(&'a str);

impl Greeter for Borrowed<'_> {
    fn greet(&self) -> &str {
        self.0
    }
}

#[provider]
struct FieldProvider<'a>(#[provide(dyn Greeter)] Borrowed<'a>);

#[provider]
#[provide(&'prov dyn Greeter, &self.0)]
struct AttrProvider<'a>(Borrowed<'a>);

fn main() {
    // Iterating a `#[provide]` can't extend the borrow of the provider or of its fields.
    let from_field: &'static dyn Greeter = {
        let name = String::from("freed");
        let provider = FieldProvider(Borrowed(&name));
        provider.iter::<&'static dyn Greeter>().next().unwrap()
    };
    let from_attr: &'static dyn Greeter = {
        let name = String::from("freed");
        let provider = AttrProvider(Borrowed(&name));
        provider.iter::<&'static dyn Greeter>().next().unwrap()
    };
    let _ = (from_field.greet(), from_attr.greet());
}
