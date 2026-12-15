use nject::{All, module, provider};

// A factory giving a type can't iterate over it: its own value would be one of them.
#[module]
#[export(u32, 1)]
#[export(u32, |values: All<u32>| values.sum())]
struct Numbers;

#[provider]
#[provide(&'prov str, "a")]
#[provide(&str, |values: All<&str>| values.last().unwrap())]
struct Provider(#[import] Numbers);

fn main() {}
