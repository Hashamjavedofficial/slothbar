//! Gives the Windows program its icon and version information.

use std::path::Path;

/// Created by `scripts/brand/build.py`, and absent from an ordinary checkout.
const ICON: &str = "../../assets/brand/windows.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Watch the folder, because Cargo would run this every time for a file that is absent.
    println!("cargo:rerun-if-changed=../../assets");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set("ProductName", "SlothBar")
        // Task Manager shows this as the program's name.
        .set("FileDescription", "SlothBar")
        .set("LegalCopyright", "Licensed under the Apache License 2.0");
    if Path::new(ICON).is_file() {
        resource.set_icon(ICON);
    }
    if let Err(error) = resource.compile() {
        // Checking the code for Windows on another system has no resource compiler.
        if cfg!(windows) {
            println!("cargo:error=the icon and version could not be added: {error}");
        } else {
            println!("cargo:warning=no icon or version information: {error}");
        }
    }
}
