//! Prints what SlothBar can use on this desktop, for bug reports. With `notify` it also shows a
//! notification.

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
    if std::env::args().nth(1).as_deref() == Some("notify") {
        let shown = slothbar_platform::notification::show("SlothBar", "A < B & C are <b>text</b>");
        println!("Notification: {shown:?}");
    }
}
