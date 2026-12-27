//! Describes the helper to Windows, and makes it load libraries from the system folder only.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|kind| kind == "msvc") {
        // LOAD_LIBRARY_SEARCH_SYSTEM32. Without it, a library planted next to the helper would run
        // with administrator rights.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set("ProductName", "SlothBar")
        .set("FileDescription", "SlothBar network speed per application")
        .set("LegalCopyright", "Licensed under the Apache License 2.0");
    if let Err(error) = resource.compile() {
        // Checking the code for Windows on another system has no resource compiler.
        if cfg!(windows) {
            println!("cargo:error=the version information could not be added: {error}");
        } else {
            println!("cargo:warning=no version information: {error}");
        }
    }
}
