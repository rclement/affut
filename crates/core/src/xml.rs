//! Tolerant parsers: unknown tags are ignored, missing ones are `None`.

use std::collections::BTreeMap;

use roxmltree::{Document, Node};

use crate::error::{Error, Result};
use crate::types::{Choice, LiveLinks, MediaFile, Setting};

pub(crate) fn parse(cmd: u32, body: &str) -> Result<Document<'_>> {
    Document::parse(body.trim_start_matches('\u{feff}').trim()).map_err(|e| Error::Unparsed {
        cmd,
        reason: e.to_string(),
    })
}

/// Text of the first element with this tag, at any depth.
pub(crate) fn text(doc: &Document, tag: &str) -> Option<String> {
    find(doc.root(), tag)
}

fn find(node: Node, tag: &str) -> Option<String> {
    node.descendants()
        .find(|n| n.has_tag_name(tag))
        .map(|n| n.text().unwrap_or("").trim().to_string())
}

fn number<T: std::str::FromStr>(node: Node, tag: &str) -> Option<T> {
    find(node, tag)?.parse().ok()
}

fn elements<'a, 'i>(
    doc: &'a Document<'i>,
    tag: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    doc.descendants().filter(move |n| n.has_tag_name(tag))
}

/// The "current values" reply is a flat run of `Cmd`/`Status` pairs.
pub(crate) fn current_values(doc: &Document) -> BTreeMap<u32, i64> {
    let mut values = BTreeMap::new();
    let mut pending = None;
    for node in doc.root_element().children().filter(Node::is_element) {
        let value = node.text().unwrap_or("").trim();
        match node.tag_name().name() {
            "Cmd" => pending = value.parse().ok(),
            "Status" => {
                if let (Some(cmd), Ok(v)) = (pending.take(), value.parse()) {
                    values.insert(cmd, v);
                }
            }
            _ => {}
        }
    }
    values
}

/// The settings menu lists options only; current values come separately.
pub(crate) fn settings_menu(doc: &Document) -> Vec<Setting> {
    elements(doc, "Item")
        .filter_map(|item| {
            let child = |tag| item.children().find(|n| n.has_tag_name(tag));
            let id = child("Cmd")?.text()?.trim().parse().ok()?;
            let key = child("Name")?.text()?.trim().to_string();
            let choices = item
                .descendants()
                .filter(|n| n.has_tag_name("Option"))
                .filter_map(|o| {
                    Some(Choice {
                        value: number(o, "Index")?,
                        label: find(o, "Id")?,
                    })
                })
                .collect();
            Some(Setting {
                id,
                key,
                choices,
                current: None,
            })
        })
        .collect()
}

pub(crate) fn files(doc: &Document) -> Vec<MediaFile> {
    elements(doc, "File")
        .filter_map(|f| {
            Some(MediaFile {
                name: find(f, "NAME")?,
                path: find(f, "FPATH")?,
                size: number(f, "SIZE"),
                time: find(f, "TIME"),
                attributes: find(f, "ATTR"),
            })
        })
        .collect()
}

pub(crate) fn live_links(doc: &Document) -> Option<LiveLinks> {
    Some(LiveLinks {
        video: text(doc, "MovieLiveViewLink").filter(|s| !s.is_empty())?,
        photo: text(doc, "PhotoLiveViewLink").filter(|s| !s.is_empty()),
    })
}
