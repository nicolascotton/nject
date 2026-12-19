use super::{FirstMessage, SecondMessage};
use nject::{injectable, module, subscriber};

#[subscriber]
fn on_first(_: &FirstMessage) -> Result<(), String> {
    println!("1: Handling first message");
    Ok(())
}

#[subscriber]
fn on_second(_: &SecondMessage) -> Result<(), String> {
    println!("1: Handling second message");
    Ok(())
}

#[injectable]
#[module]
#[subscribe(on_first, on_second)]
pub struct FirstModule;
