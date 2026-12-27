//! Notifications through the desktop's own service, which every common desktop provides.

use std::collections::HashMap;

use futures_lite::future::block_on;
use zbus::{Connection, Variant};

use crate::ShellError;

const SERVICE: &str = "org.freedesktop.Notifications";

pub(crate) fn notify(title: &str, body: &str) -> Result<(), ShellError> {
    block_on(async {
        let connection = Connection::session().await?;
        send(&connection, title, body).await
    })
    .map_err(|error| ShellError::System(error.to_string()))
}

async fn send(connection: &Connection, title: &str, body: &str) -> zbus::Result<()> {
    let hints = HashMap::from([("desktop-entry", Variant::from("slothbar"))]);
    let replaces = 0_u32;
    let no_actions: &[&str] = &[];
    let system_default = -1_i32;
    connection
        .call_method(
            Some(SERVICE),
            "/org/freedesktop/Notifications",
            Some(SERVICE),
            "Notify",
            &(
                "SlothBar",
                replaces,
                "slothbar",
                title,
                escape(body),
                no_actions,
                hints,
                system_default,
            ),
        )
        .await?;
    Ok(())
}

/// Desktops may read the body as markup.
fn escape(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
