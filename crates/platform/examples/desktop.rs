//! Prints what SlothBar can use on this desktop, for bug reports.

fn main() {
    let shell = slothbar_platform::current();
    println!("{:#?}", shell.capabilities());
    match shell.monitors() {
        Ok(monitors) => println!("{monitors:#?}"),
        Err(error) => println!("Displays: {error}"),
    }
    match shell.taskbars() {
        Ok(taskbars) => println!("{taskbars:#?}"),
        Err(error) => println!("Panels: {error}"),
    }
}
