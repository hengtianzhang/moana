//! 读取示例入口及其模块说明。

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
        ("startup", "启动与运行时", Vec::new()),
        ("cpu", "CPU 能力", Vec::new()),
        ("memory", "能力空间与虚拟内存", Vec::new()),
        ("threads", "线程与调度", Vec::new()),
        ("ipc", "IPC 与通知", Vec::new()),
        ("exceptions", "故障、调试与中断", Vec::new()),
        ("power", "电源管理", Vec::new()),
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
