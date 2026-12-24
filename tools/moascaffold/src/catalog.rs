//! Read the example entry point and module documentation.

use std::io::{self, Error};

use toml::Value;

use crate::assets::Assets;
use crate::example::ExampleGroup;

pub(crate) fn read(assets: &Assets<'_>) -> io::Result<Vec<ExampleGroup>> {
    let manifest: toml::Table =
        assets.get("examples/qexample/Cargo.toml")?.parse().map_err(Error::other)?;
    let bins = manifest
        .get("bin")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::other("missing example binaries"))?;
    let mut categories = [
        ("startup", "Startup and runtime", Vec::new()),
        ("cpu", "CPU capabilities", Vec::new()),
        ("memory", "Capability spaces and virtual memory", Vec::new()),
        ("threads", "Threads and scheduling", Vec::new()),
        ("ipc", "IPC and notifications", Vec::new()),
        ("exceptions", "Faults, debugging and interrupts", Vec::new()),
        ("power", "Power management", Vec::new()),
    ];
    for bin in bins {
        let name = bin
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::other("missing example name"))?;
        let file = bin
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::other("missing example path"))?;
        let category = if file == "src/main.rs" {
            Some("startup")
        } else {
            file.strip_prefix("src/bin/").and_then(|tail| tail.split_once('/')).map(|(key, _)| key)
        };
        let (_, _, items) = categories
            .iter_mut()
            .find(|(key, ..)| Some(*key) == category)
            .ok_or_else(|| Error::other(format!("unknown example category: {file}")))?;
        let source = assets.get(&format!("examples/qexample/{file}"))?;
        let description = source
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("//! "))
            .ok_or_else(|| Error::other(format!("{file} needs a module description")))?;
        items.push((name.to_owned(), description.to_owned()));
    }
    Ok(categories
        .into_iter()
        .filter(|(_, _, items)| !items.is_empty())
        .map(|(_, title, items)| ExampleGroup { title: title.to_owned(), items })
        .collect())
}
