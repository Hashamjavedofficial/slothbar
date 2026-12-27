//! The tray menu over the `com.canonical.dbusmenu` interface.
//!
//! The desktop draws the menu, so it follows the desktop's theme and accessibility settings.

use std::collections::HashMap;
use std::sync::Arc;

use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Variant, fdo};

use super::tray::Shared;
use crate::tray::{TrayEvent, TrayMenuItem};

/// Where the menu is served. Some panels look only here.
pub const PATH: &str = "/MenuBar";

type Properties = HashMap<String, OwnedVariant>;
type Node = (i32, Properties, Vec<OwnedVariant>);

pub struct Menu(pub Arc<Shared>);

/// The number of a menu line. Zero is the menu itself.
fn id(index: usize) -> i32 {
    i32::try_from(index + 1).unwrap_or(i32::MAX)
}

fn owned(value: impl Into<Variant<'static>>) -> fdo::Result<OwnedVariant> {
    OwnedVariant::try_from(value.into()).map_err(|error| fdo::Error::Failed(error.to_string()))
}

fn properties(item: &TrayMenuItem) -> fdo::Result<Properties> {
    // An underscore marks the next letter as a shortcut unless it is doubled.
    let label = |text: &str| owned(text.replace('_', "__"));
    Ok(match item {
        TrayMenuItem::Command { label: text, .. } => [("label".to_owned(), label(text)?)].into(),
        TrayMenuItem::Text(text) => [
            ("label".to_owned(), label(text)?),
            ("enabled".to_owned(), owned(false)?),
        ]
        .into(),
        TrayMenuItem::Separator => [("type".to_owned(), owned("separator")?)].into(),
    })
}

fn root_properties() -> fdo::Result<Properties> {
    Ok([("children-display".to_owned(), owned("submenu")?)].into())
}

/// Whether only texts differ, so that an open menu can stay open.
pub fn same_structure(before: &[TrayMenuItem], after: &[TrayMenuItem]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|pair| match pair {
            (
                TrayMenuItem::Command { command: a, .. },
                TrayMenuItem::Command { command: b, .. },
            ) => a == b,
            (TrayMenuItem::Text(_), TrayMenuItem::Text(_))
            | (TrayMenuItem::Separator, TrayMenuItem::Separator) => true,
            _ => false,
        })
}

/// The lines of `after` that differ from `before`, with their properties.
pub fn changed(
    before: &[TrayMenuItem],
    after: &[TrayMenuItem],
) -> fdo::Result<Vec<(i32, Properties)>> {
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter(|(_, (before, after))| before != after)
        .map(|(index, (_, after))| Ok((id(index), properties(after)?)))
        .collect()
}

impl Menu {
    fn find(&self, wanted: i32) -> fdo::Result<Properties> {
        if wanted == 0 {
            return root_properties();
        }
        self.0
            .state()
            .menu
            .iter()
            .enumerate()
            .find(|(index, _)| id(*index) == wanted)
            .map_or_else(
                || Err(fdo::Error::InvalidArgs("no such menu item".to_owned())),
                |(_, item)| properties(item),
            )
    }

    /// Handles a click. Returns whether the line exists.
    fn choose(&self, wanted: i32, event: &str) -> bool {
        let command = match self
            .0
            .state()
            .menu
            .iter()
            .enumerate()
            .find(|(index, _)| id(*index) == wanted)
        {
            Some((_, TrayMenuItem::Command { command, .. })) => Some(*command),
            Some(_) => None,
            None => return wanted == 0,
        };
        if let Some(command) = command
            && event == "clicked"
        {
            self.0.report(TrayEvent::Command(command));
        }
        true
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> fdo::Result<(u32, Node)> {
        // Read the revision first: if the menu changes in between, the desktop asks again.
        let revision = self.0.revision();
        let mut children = Vec::new();
        if parent_id == 0 && recursion_depth != 0 {
            for (index, item) in self.0.state().menu.iter().enumerate() {
                let node: Node = (id(index), properties(item)?, Vec::new());
                children.push(owned(Variant::from(node))?);
            }
        }
        Ok((revision, (parent_id, self.find(parent_id)?, children)))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> fdo::Result<Vec<(i32, Properties)>> {
        let lines = i32::try_from(self.0.state().menu.len()).unwrap_or(i32::MAX);
        let ids = if ids.is_empty() {
            (0..=lines).collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter(|id| (0..=lines).contains(id))
            .map(|id| Ok((id, self.find(id)?)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        self.find(id)?
            .remove(name)
            .ok_or_else(|| fdo::Error::InvalidArgs("no such property".to_owned()))
    }

    fn event(
        &self,
        id: i32,
        event_id: &str,
        _data: Variant<'_>,
        _timestamp: u32,
    ) -> fdo::Result<()> {
        if self.choose(id, event_id) {
            Ok(())
        } else {
            Err(fdo::Error::InvalidArgs("no such menu item".to_owned()))
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter(|(id, event, _, _)| !self.choose(*id, event))
            .map(|(id, ..)| id)
            .collect()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    pub async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    pub async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated: Vec<(i32, Properties)>,
        removed: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;
}
